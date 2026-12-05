//! One stopped-owner helper repair with durable project and artifact custody.
mod owner;
pub(super) use owner::Owner;

use super::digest;
use anyhow::{Context, Result, ensure};
use nw_domain::commands::decode_json;
use serde_json::{Value, json};
use std::{
    fs::{self, File, Metadata},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::fs::MetadataExt,
    path::Path,
    process::Command,
};

const MAX_JSON: u64 = 1024 * 1024;
const HELPER: &str = "ffprobe";
const PROJECT_NAME: &str = "Packaged helper repair custody";

fn read_json(path: &Path) -> Result<Value> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Missing ordinary repair fixture response"
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_JSON + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_JSON,
        "Repair fixture response exceeds its limit"
    );
    Ok(decode_json(&bytes)?)
}

fn text<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    value[name]
        .as_str()
        .filter(|text| !text.is_empty())
        .with_context(|| format!("Missing repair fixture response field {name}"))
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str().context("Non-UTF-8 repair fixture path")
}

fn file(path: &Path, bytes: u64, writable: bool) -> Result<(File, Metadata)> {
    use rustix::fs::{Mode, OFlags};
    let access = if writable {
        OFlags::RDWR
    } else {
        OFlags::RDONLY
    };
    let handle = File::from(rustix::fs::open(
        path,
        access | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    let metadata = handle.metadata()?;
    ensure!(
        metadata.is_file()
            && metadata.len() == bytes
            && metadata.nlink() == 1
            && metadata.uid() == rustix::process::geteuid().as_raw()
            && metadata.mode() & 0o7777 == 0o700,
        "Repair fixture requires the ordinary private single-link executable"
    );
    Ok((handle, metadata))
}

fn same_identity(left: &Metadata, right: &Metadata) -> bool {
    left.dev() == right.dev() && left.ino() == right.ino()
}

struct Snapshot {
    project: Value,
    clip: Value,
    source: Value,
    job: Value,
    manifest: Value,
}

fn projection(value: &Value, revision: &str, kind: &str) -> Result<Value> {
    let mut row = value["result"].clone();
    ensure!(
        value["receipt_id"].is_null()
            && row["project_revision"] == revision
            && row["projection"] == kind,
        "Repair fixture query did not return the exact project revision"
    );
    let fields = row.as_object_mut().context("Missing project projection")?;
    for transient in ["snapshot_id", "snapshot_expires_at", "event_cursor"] {
        ensure!(
            fields.remove(transient).is_some(),
            "Missing canonical project projection metadata"
        );
    }
    Ok(row)
}

fn same_receipt(before: &Value, after: &Value) -> Result<()> {
    let receipt = text(before, "receipt_id")?;
    ensure!(
        after["receipt_id"] == receipt && before["result"] == after["result"],
        "A durable repair fixture replay produced a different receipt or mutation result"
    );
    Ok(())
}

pub(super) fn verify(
    mut owner: Owner,
    state: &Path,
    work: &Path,
    media: (&Path, &Value),
    command: &impl Fn() -> Command,
    first_export: &Value,
    executable_sha256: &str,
) -> Result<Value> {
    let scratch = nw_platform::security::private_directory(&work.join("repair custody"))?;
    let quickstart = work.join("first export");
    let scoped = read_json(&quickstart.join("scope.json"))?;
    let register = read_json(&quickstart.join("register.json"))?;
    let submit = read_json(&quickstart.join("submit.json"))?;
    let plan = read_json(&quickstart.join("review.json"))?;
    let waited = read_json(&quickstart.join("wait.json"))?;
    let original_manifest = read_json(&quickstart.join("manifest.json"))?;
    let scope = text(&scoped["result"], "replay_scope")?;
    let asset = text(&register["result"], "id")?;
    let job = text(&submit["result"], "job_id")?;
    let plan_id = text(&plan["result"], "id")?;
    let plan_hash = text(&plan["result"], "hash")?;
    let artifact = format!("job-{job}");
    let output_sha = text(&first_export["output"], "sha256")?;
    let output_size = first_export["output"]["bytes"]
        .as_u64()
        .context("Missing quickstart output bytes")?
        .to_string();
    ensure!(
        plan["result"]["source"]["id"] == asset
            && plan["result"]["source_sha256"] == first_export["fixture"]["sha256"]
            && first_export["plan_hash"] == plan_hash
            && waited["result"]["id"] == job
            && waited["result"]["state"] == "succeeded"
            && waited["result"]["plan"]["hash"] == plan_hash
            && waited["result"]["artifact"]["sha256"] == output_sha
            && original_manifest["result"]["artifact_id"] == artifact
            && original_manifest["result"]["job_id"] == job
            && original_manifest["result"]["plan_id"] == plan_id
            && original_manifest["result"]["sha256"] == output_sha
            && original_manifest["result"]["encoded_byte_count"] == output_size
            && digest(&quickstart.join("verified.mp4"))? == first_export["output"],
        "Repair fixture must start with the exact accepted and retained quickstart output"
    );
    let call = |owner: &mut Owner, stage: &str, args: &[&str]| {
        owner.check(state)?;
        owner::call(command(), &scratch.join(format!("{stage}.json")), args)
            .with_context(|| format!("Packaged repair fixture step {stage}"))
    };
    let create_args = [
        "projects",
        "create",
        "--name",
        PROJECT_NAME,
        "--replay-scope",
        scope,
        "--idempotency-key",
        "embedded-repair-project",
    ];
    let create = call(&mut owner, "project-create", &create_args)?;
    let project_id = text(&create["result"], "project_id")?;
    let root_bin = text(&create["result"], "root_bin_id")?;
    let sequence = call(
        &mut owner,
        "sequence-create",
        &[
            "sequences",
            "create",
            "--project",
            project_id,
            "--expected-revision",
            "0",
            "--name",
            "Packaged source",
            "--width",
            "64",
            "--height",
            "48",
            "--frame-rate",
            "4",
            "--video-track",
            "Picture",
            "--replay-scope",
            scope,
            "--idempotency-key",
            "embedded-repair-sequence",
        ],
    )?;
    let sequence_id = text(&sequence["result"]["created"], "sequence_id")?;
    let track = text(&sequence["result"]["created"]["tracks"][0], "id")?;
    let place_args = [
        "clips",
        "place",
        "--project",
        project_id,
        "--expected-revision",
        "1",
        "--sequence",
        sequence_id,
        "--track",
        track,
        "--asset",
        asset,
        "--stream-index",
        "0",
        "--source-start",
        "0",
        "--source-end",
        "1/4",
        "--sequence-start",
        "0",
        "--replay-scope",
        scope,
        "--idempotency-key",
        "embedded-repair-clip",
    ];
    let placed = call(&mut owner, "clip-place", &place_args)?;
    let clip_id = placed["result"]["created"]["clip_ids"][0]
        .as_str()
        .context("Missing repair clip ID")?;
    let source_id = text(&placed["result"]["created"], "source_id")?;
    let revision = text(&placed["result"], "revision")?;
    ensure!(
        revision == "2",
        "Repair fixture clip placement revision differs"
    );
    let summary_args = [
        "projects",
        "inspect",
        "--project",
        project_id,
        "--revision",
        revision,
        "--projection",
        "summary",
    ];
    let clip_args = [
        "projects",
        "inspect",
        "--project",
        project_id,
        "--revision",
        revision,
        "--projection",
        "entity",
        "--entity",
        clip_id,
    ];
    let source_args = [
        "projects",
        "inspect",
        "--project",
        project_id,
        "--revision",
        revision,
        "--projection",
        "entity",
        "--entity",
        source_id,
    ];
    let job_args = ["jobs", "inspect", job];
    let manifest_args = ["artifacts", "manifest", "--artifact-id", &artifact];
    let stable = |owner: &mut Owner, phase: &str, file: &str, args: &[&str]| {
        call(owner, &format!("{phase}-{file}"), args)
    };
    let snapshot = |owner: &mut Owner, phase: &str, writer_status: &str| -> Result<Snapshot> {
        let mut project = projection(
            &stable(owner, phase, "project", &summary_args)?,
            revision,
            "summary",
        )?;
        // The live owner holds the writer lease. Replaying a stored receipt leaves it available.
        let observed_writer = project
            .as_object_mut()
            .and_then(|fields| fields.remove("writer_status"))
            .context("Missing repair fixture project writer status")?;
        ensure!(
            observed_writer == writer_status && project["read_only"] == false,
            "Repair fixture expected an editable project with writer status {writer_status} at {phase}"
        );
        Ok(Snapshot {
            project,
            clip: projection(
                &stable(owner, phase, "clip", &clip_args)?,
                revision,
                "entity",
            )?,
            source: projection(
                &stable(owner, phase, "source", &source_args)?,
                revision,
                "entity",
            )?,
            job: stable(owner, phase, "job", &job_args)?["result"].clone(),
            manifest: stable(owner, phase, "manifest", &manifest_args)?["result"].clone(),
        })
    };
    let before = snapshot(&mut owner, "before", "this_owner")?;
    ensure!(
        before.project["project_id"] == project_id
            && before.project["root_bin_id"] == root_bin
            && before.project["name"] == PROJECT_NAME
            && before.clip["entity"]["id"] == clip_id
            && before.clip["entity"]["source_id"] == source_id
            && before.source["entity"]["id"] == source_id
            && before.source["entity"]["asset_id"] == asset
            && before.source["entity"]["content_sha256"] == first_export["fixture"]["sha256"]
            && before.job["id"] == job
            && before.job["state"] == "succeeded"
            && before.job["plan"]["hash"] == plan_hash
            && before.manifest == original_manifest["result"],
        "Repair fixture project, accepted job or source custody differs"
    );
    let root_id = owner.root_id().clone();
    let epoch = owner.epoch().clone();
    owner.stop(state)?;

    let (tools, expected_helpers) = media;
    ensure!(
        tools.canonicalize()? == tools,
        "Repair fixture helper directory is redirected"
    );
    let helper = tools.join(HELPER);
    let helper_before = &expected_helpers[HELPER];
    ensure!(
        digest(&helper)? == *helper_before,
        "Repair target no longer matches the qualified embedded component"
    );
    let bytes = helper_before["bytes"]
        .as_u64()
        .context("Missing original helper length")?;
    let (mut original, old_inode) = file(&helper, bytes, true)?;
    let mut byte = [0u8; 1];
    original.read_exact(&mut byte)?;
    ensure!(
        byte[0] == 0x7f,
        "Repair fixture FFprobe must begin with the native executable marker"
    );
    original.seek(SeekFrom::Start(0))?;
    original.write_all(&[byte[0] ^ 1])?;
    original.sync_all()?;
    drop(original);
    let (_, damaged_inode) = file(&helper, bytes, false)?;
    let damaged = digest(&helper)?;
    ensure!(
        same_identity(&damaged_inode, &old_inode)
            && damaged["bytes"] == bytes
            && damaged["sha256"] != helper_before["sha256"],
        "Repair fixture fault did not change exactly the admitted helper bytes"
    );

    let mut repaired = Owner::start(command(), state, executable_sha256, epoch.as_str())?;
    ensure!(
        repaired.root_id() == &root_id && repaired.epoch() != &epoch,
        "Repaired owner did not reopen the same root under a new epoch"
    );
    let (_, new_inode) = file(&helper, bytes, false)?;
    ensure!(
        new_inode.dev() == old_inode.dev()
            && !same_identity(&new_inode, &old_inode)
            && digest(&helper)? == *helper_before,
        "Fresh packaged owner did not restore exact private helper bytes on a distinct inode"
    );
    let cpu = call(
        &mut repaired,
        "repaired-cpu-smoke",
        &["media", "capabilities", "refresh", "--force"],
    )?;
    ensure!(
        cpu["result"]["cpu_round_trip"] == "exercised",
        "The repaired owner did not exercise the packaged CPU smoke"
    );
    for name in super::TOOLS {
        let expected = &expected_helpers[name];
        let observed = &cpu["result"][name];
        ensure!(
            observed["sha256"] == expected["sha256"]
                && text(observed, "bytes")?.parse::<u64>()?
                    == expected["bytes"]
                        .as_u64()
                        .context("Missing qualified helper length")?
                && digest(&tools.join(name))? == *expected,
            "The CPU smoke did not use the qualified embedded media helpers"
        );
    }
    same_receipt(
        &create,
        &call(&mut repaired, "project-replay", &create_args)?,
    )?;
    same_receipt(&placed, &call(&mut repaired, "clip-replay", &place_args)?)?;
    same_receipt(
        &submit,
        &call(
            &mut repaired,
            "job-replay",
            &[
                "jobs",
                "submit",
                "--plan",
                plan_id,
                "--plan-hash",
                plan_hash,
                "--replay-scope",
                scope,
                "--idempotency-key",
                "quickstart-export",
            ],
        )?,
    )?;
    let after = snapshot(&mut repaired, "after", "available")?;
    for (subject, before, after) in [
        ("project summary", &before.project, &after.project),
        ("placed clip", &before.clip, &after.clip),
        ("registered source", &before.source, &after.source),
        ("terminal job", &before.job, &after.job),
        ("artifact manifest", &before.manifest, &after.manifest),
    ] {
        ensure!(after == before, "Repair changed the retained {subject}");
    }
    let saved = scratch.join("verified-after-repair.mp4");
    call(
        &mut repaired,
        "artifact-save",
        &[
            "artifacts",
            "save",
            "--artifact-id",
            &artifact,
            "--expected-sha256",
            output_sha,
            "--out",
            path_text(&saved)?,
        ],
    )?;
    ensure!(
        digest(&saved)? == first_export["output"]
            && digest(&quickstart.join("output.mp4"))? == first_export["output"],
        "Repair changed the retained export or the output retrieved after restart"
    );
    let new_epoch = repaired.epoch().clone();
    repaired.stop(state)?;
    Ok(json!({
        "schema_version":1,"scope":"linux_x64_single_same_size_embedded_ffprobe_repair",
        "release_qualified":false,"executable_sha256":executable_sha256,
        "root_id":root_id,"before_epoch":epoch,"after_epoch":new_epoch,"both_owned_owners_exited_cleanly":true,
        "helper":{"name":HELPER,"restored":helper_before,"damaged":damaged,"same_filesystem_distinct_inode":true},
        "project":{"id":project_id,"revision":revision,"clip_id":clip_id,"source_id":source_id,"source_asset_id":asset,
            "create_receipt_id":create["receipt_id"],"clip_receipt_id":placed["receipt_id"]},
        "job":{"id":job,"state":"succeeded","plan_sha256":plan_hash,"receipt_id":submit["receipt_id"]},
        "artifact":{"id":artifact,"identity":first_export["output"],"retrieved_same_bytes_after_restart":true},
        "post_repair_cpu_round_trip":"exercised",
    }))
}
