//! Observe strict profile admission in the protected hosted Windows CPU run.

use super::{register, text, with_owner_closed};
use crate::{
    application_lifecycle::owner::Owner,
    overlap::closure_receipt,
    owner_case_inputs::{GPU_REJECTION_DEVICE, packaged_nvenc},
    preflight_contract::{FRAMES, HEIGHT, WIDTH},
    windows::{hash_bytes, hash_file},
};
use anyhow::{Context, Result, ensure};
use nw_domain::{media_execution::exact, views::SnapshotPage};
use nw_platform::security::{private_directory, write_private};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const SOURCE: &str = "hosted-nvenc-source-profile";
const DEVICE: &str = "hosted-nvenc-required-device";
const SETTINGS: &str = "hosted-nvenc-profile-settings";
const SOURCE_MESSAGE: &str = "The reviewed NVIDIA encoder takes a limited-range BT.709 H.264 source from 64×64 through 1920×1080";
const SETTINGS_MESSAGE: &str = "The NVIDIA profile requires H.264 Matroska, the balanced preset, no audio, and at most horizontal mirroring. Its quality is fixed at CQP 18.";

pub(crate) struct ProfileRefusalObservation {
    schema_version: u8,
    scope: &'static str,
    release_qualified: bool,
    hardware_media_exercised: bool,
    source_and_controls: [Refusal; 3],
    jobs_and_artifacts_before: Inventory,
    jobs_and_artifacts_after: Inventory,
    encoded_sources: [SourceIdentity; 2],
    owner_job_closure: Value,
}

struct Refusal {
    request_id: String,
    fixture: &'static str,
    request_sha256: String,
    response_sha256: String,
    code: String,
    field: String,
    retryable: bool,
    plan_result_present: bool,
    mutation_receipt_present: bool,
    destination_exists: bool,
}

struct Inventory {
    jobs: usize,
    artifacts: usize,
}

struct SourceIdentity {
    fixture: &'static str,
    codec: &'static str,
    encoded_bytes: u64,
    encoded_sha256: String,
}

impl ProfileRefusalObservation {
    pub(crate) fn into_wire(self) -> Value {
        json!({
            "schema_version": self.schema_version,
            "scope": self.scope,
            "release_qualified": self.release_qualified,
            "hardware_media_exercised": self.hardware_media_exercised,
            "source_and_controls": self.source_and_controls.map(Refusal::into_wire),
            "jobs_and_artifacts_before": self.jobs_and_artifacts_before.into_wire(),
            "jobs_and_artifacts_after": self.jobs_and_artifacts_after.into_wire(),
            "encoded_sources": self.encoded_sources.map(SourceIdentity::into_wire),
            "owner_job_closure": self.owner_job_closure,
        })
    }
}

impl Refusal {
    fn into_wire(self) -> Value {
        json!({
            "request_id": self.request_id,
            "fixture": self.fixture,
            "request_sha256": self.request_sha256,
            "response_sha256": self.response_sha256,
            "code": self.code,
            "field": self.field,
            "retryable": self.retryable,
            "plan_result_present": self.plan_result_present,
            "mutation_receipt_present": self.mutation_receipt_present,
            "destination_exists": self.destination_exists,
        })
    }
}

impl Inventory {
    fn into_wire(self) -> Value {
        json!({"jobs":self.jobs,"artifacts":self.artifacts})
    }
}

impl SourceIdentity {
    fn into_wire(self) -> Value {
        json!({
            "fixture": self.fixture,
            "codec": self.codec,
            "encoded_bytes": self.encoded_bytes,
            "encoded_sha256": self.encoded_sha256,
        })
    }
}

struct Source {
    path: PathBuf,
    identity: SourceIdentity,
}

impl Source {
    fn open(
        root: &Path,
        fixtures: &[Value],
        fixture: &'static str,
        codec: &'static str,
    ) -> Result<Self> {
        let row = fixtures
            .iter()
            .find(|row| row["id"] == fixture)
            .context("Missing protected profile refusal fixture")?;
        let path = root.join(format!("{fixture}.mkv"));
        let (encoded_bytes, encoded_sha256) = hash_file(&path)?;
        let stream = &row["stream"];
        ensure!(
            row["encoded"] == json!({"bytes":encoded_bytes,"sha256":encoded_sha256})
                && stream["codec_name"] == codec
                && stream["codec_type"] == "video"
                && stream["pix_fmt"] == "yuv420p"
                && stream["width"] == WIDTH
                && stream["height"] == HEIGHT
                && stream["nb_read_packets"].as_str().map(exact).transpose()?
                    == Some(FRAMES as u64)
                && stream["color_range"] == "tv"
                && ["color_space", "color_transfer", "color_primaries"]
                    .into_iter()
                    .all(|field| stream[field] == "bt709"),
            "Protected profile refusal fixture differs from its encoded or stream identity"
        );
        Ok(Self {
            path,
            identity: SourceIdentity {
                fixture,
                codec,
                encoded_bytes,
                encoded_sha256,
            },
        })
    }

    fn unchanged(&self) -> Result<()> {
        let (bytes, digest) = hash_file(&self.path)?;
        ensure!(
            bytes == self.identity.encoded_bytes && digest == self.identity.encoded_sha256,
            "The profile refusal changed a protected source"
        );
        Ok(())
    }
}

fn destination(directory: &Path, request_id: &str) -> PathBuf {
    directory.join(format!("{request_id}.mkv"))
}

fn empty_page(value: Value, projection: &str) -> Result<usize> {
    let read: SnapshotPage<Value> = serde_json::from_value(value)?;
    ensure!(
        read.schema_version == 1
            && read.projection == projection
            && read.count_accuracy == "exact"
            && read.items.is_empty()
            && read.next_cursor.is_none()
            && read.total_count == 0,
        "A strict GPU profile refusal encountered unexpected retained work"
    );
    Ok(read.total_count)
}

async fn empty_inventory(owner: &Owner<'_>) -> Result<Inventory> {
    let jobs = owner.required(&["jobs", "list", "--limit", "1"]).await?;
    let artifacts = owner
        .required(&["artifacts", "list", "--limit", "1"])
        .await?;
    Ok(Inventory {
        jobs: empty_page(jobs, "jobs.summary.v1")?,
        artifacts: empty_page(artifacts, "artifacts.summary.v1")?,
    })
}

struct Attempt<'a> {
    request_id: &'static str,
    fixture: &'static str,
    asset: &'a str,
    settings: &'a Value,
    expected: (&'static str, &'static str, Option<&'static str>),
}

impl Attempt<'_> {
    async fn observe(&self, owner: &Owner<'_>, directory: &Path) -> Result<Refusal> {
        let output = destination(directory, self.request_id);
        ensure!(
            !output.try_exists()?,
            "The profile refusal destination already exists"
        );
        let request = directory.join(format!("{}.json", self.request_id));
        let bytes = serde_json::to_vec(&json!({
            "api_version":1, "request_id":self.request_id,
            "command":{"id":"media.encode","version":1},
            "params":{"asset_id":self.asset,"output":text(&output)?,"settings":self.settings},
        }))?;
        write_private(&request, &bytes, false)?;
        let (response, response_sha256) = owner
            .call_query(&["request", "--file", text(&request)?], 30)
            .await?;
        let error = response
            .error
            .context("Packaged GPU profile refusal returned no typed error")?;
        let (code, field, message) = self.expected;
        let plan_result_present = response.result.is_some();
        let mutation_receipt_present = response.receipt_id.is_some();
        let destination_exists = output.try_exists()?;
        ensure!(
            response.request_id == self.request_id
                && !response.ok
                && !plan_result_present
                && !mutation_receipt_present
                && error.code == code
                && error.field.as_deref() == Some(field)
                && !error.retryable
                && message.is_none_or(|expected| error.message == expected)
                && !destination_exists,
            "The packaged query differed from the expected typed refusal ({})",
            self.request_id
        );
        Ok(Refusal {
            request_id: response.request_id,
            fixture: self.fixture,
            request_sha256: hash_bytes(&bytes),
            response_sha256,
            code: error.code,
            field: error
                .field
                .context("The profile refusal did not identify its field")?,
            retryable: error.retryable,
            plan_result_present,
            mutation_receipt_present,
            destination_exists,
        })
    }
}

pub(crate) async fn exercise(
    app: &Path,
    app_sha256: [u8; 32],
    root: &Path,
    fixtures: &[Value],
    reports: &Path,
) -> Result<ProfileRefusalObservation> {
    let hevc = Source::open(root, fixtures, "hevc_8bit", "hevc")?;
    let h264 = Source::open(root, fixtures, "h264_8bit", "h264")?;
    let directory = reports.join("unsupported-gpu-profile");
    ensure!(
        !directory.try_exists()?,
        "The profile refusal working directory already exists"
    );
    let directory = private_directory(&directory)?;
    let state = directory.join("state");
    let (observed, closed) = with_owner_closed(app, app_sha256, &state, async {
        let executable_digest = hex::encode(app_sha256);
        let owner = Owner::open(app, &executable_digest, &state)?;
        let before = empty_inventory(&owner).await?;
        let registered_hevc = register(app, &state, &hevc.path, "unsupported-profile-hevc").await?;
        let registered_h264 = register(app, &state, &h264.path, "unsupported-profile-h264").await?;
        ensure!(
            registered_hevc.fixture_sha256 == hevc.identity.encoded_sha256
                && registered_h264.fixture_sha256 == h264.identity.encoded_sha256
                && registered_hevc.id != registered_h264.id,
            "The profile refusal registrations do not match the independent fixtures"
        );
        let settings = packaged_nvenc::settings(Some(GPU_REJECTION_DEVICE));
        let mut forbidden_crf = settings.clone();
        forbidden_crf["crf"] = json!(18);
        let attempts = [
            Attempt {
                request_id: SOURCE,
                fixture: hevc.identity.fixture,
                asset: &registered_hevc.id,
                settings: &settings,
                expected: (
                    "GPU_PROFILE_UNSUPPORTED",
                    "settings.compute.profile",
                    Some(SOURCE_MESSAGE),
                ),
            },
            Attempt {
                request_id: DEVICE,
                fixture: h264.identity.fixture,
                asset: &registered_h264.id,
                settings: &settings,
                expected: ("GPU_ROUTE_UNAVAILABLE", "settings.compute.device", None),
            },
            Attempt {
                request_id: SETTINGS,
                fixture: h264.identity.fixture,
                asset: &registered_h264.id,
                settings: &forbidden_crf,
                expected: (
                    "GPU_PROFILE_UNSUPPORTED",
                    "settings.compute.profile",
                    Some(SETTINGS_MESSAGE),
                ),
            },
        ];
        let refusals = [
            attempts[0].observe(&owner, &directory).await?,
            attempts[1].observe(&owner, &directory).await?,
            attempts[2].observe(&owner, &directory).await?,
        ];
        let after = empty_inventory(&owner).await?;
        Ok((before, refusals, after))
    })
    .await?;
    let (before, refusals, after) = observed;
    hevc.unchanged()?;
    h264.unchanged()?;
    for refusal in &refusals {
        ensure!(
            !destination(&directory, &refusal.request_id).try_exists()?,
            "The profile refusal left a destination after native owner closure"
        );
    }
    fs::remove_dir_all(directory)?;
    Ok(ProfileRefusalObservation {
        schema_version: 1,
        scope: "hosted_windows_x64_packaged_pre_gpu_profile_refusal",
        release_qualified: false,
        hardware_media_exercised: false,
        source_and_controls: refusals,
        jobs_and_artifacts_before: before,
        jobs_and_artifacts_after: after,
        encoded_sources: [hevc.identity, h264.identity],
        owner_job_closure: closure_receipt(&closed),
    })
}
