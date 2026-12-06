//! Authenticate the staged manifests, package, fixtures, and case inputs.

use super::{
    MIB, digest, observations, one, owner_case_inputs, policy, read_file, read_json, sha256, text,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::Path;

pub(super) struct PreparationIdentity<'a> {
    pub(super) source: &'a str,
    pub(super) candidate_run: &'a str,
    pub(super) candidate_artifact: &'a str,
    pub(super) bundle_run: &'a str,
    pub(super) bundle_attempt: u64,
    pub(super) package_profile_sha256: &'a str,
}

pub(super) struct ManifestPins<'a> {
    pub(super) candidate: &'a str,
    pub(super) bundle: &'a str,
}

pub(super) struct PreparedFamily {
    pub(super) candidate: Value,
    pub(super) bundle: Value,
    pub(super) package: Value,
    pub(super) fixtures: Value,
    pub(super) case_inputs: Value,
    pub(super) candidate_sha: String,
    pub(super) bundle_sha: String,
}

pub(super) fn authenticate_preparation(
    work: &Path,
    identity: &PreparationIdentity<'_>,
    pins: Option<ManifestPins<'_>>,
) -> Result<PreparedFamily> {
    let bytes = read_file(&work.join("candidate/candidate-manifest.json"), MIB)?;
    let candidate_sha = sha256(&bytes);
    let candidate_root = work.join("bundle");
    ensure!(
        read_file(&candidate_root.join("candidate-manifest.json"), MIB)? == bytes,
        "The bundle retained a different immutable candidate manifest"
    );
    let candidate: Value = serde_json::from_slice(&bytes)?;
    let target = &candidate["owner_target"];
    ensure!(
        candidate["schema_version"] == 1
            && candidate["source_sha"] == identity.source
            && target["platform"] == "windows-x64",
        "Immutable candidate source or target differs"
    );
    let (bundle, _, bundle_sha) = read_json(
        &candidate_root.join("owner-preflight-manifest.json"),
        16 * 1024,
    )?;
    ensure!(
        pins.is_none_or(|pins| pins.candidate == candidate_sha && pins.bundle == bundle_sha),
        "The staged manifests differ from the independently authenticated bytes"
    );
    ensure!(
        bundle["schema_version"] == 1
            && bundle["scope"] == policy::SCOPE
            && bundle["source_sha"] == identity.source
            && bundle["candidate_sha256"] == candidate_sha
            && bundle["candidate_run_id"] == identity.candidate_run
            && bundle["candidate_manifest_artifact_id"] == identity.candidate_artifact
            && bundle["bundle_run_id"] == identity.bundle_run
            && bundle["bundle_run_attempt"] == identity.bundle_attempt,
        "The protected bundle does not identify the selected candidate, run and attempt"
    );
    let harness = digest(&bundle, "harness_sha256")?;
    ensure!(
        sha256(&read_file(
            &candidate_root.join("numera-qualify.exe"),
            32 * MIB
        )?) == harness,
        "The verified preflight harness checksum differs"
    );
    let (source_policy, _, policy_sha) = read_json(
        &candidate_root.join("owner-preflight-policy.json"),
        16 * 1024,
    )?;
    ensure!(
        source_policy == policy::policy() && bundle["device_policy_sha256"] == policy_sha,
        "The bundle policy differs from the checked-out trusted preflight source"
    );

    let release_tag = text(&candidate, "release_tag", 32)?;
    let release = release_tag
        .strip_prefix('v')
        .context("Invalid candidate release tag")?;
    ensure!(
        release.split('.').count() == 3
            && release.split('.').all(|segment| {
                !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_digit())
            }),
        "Invalid candidate release version"
    );
    let verification = format!("numera-wiz-{release}-windows-x64-verification.json");
    let package_asset = one(&candidate["assets"], "name", &verification)?;
    let (package, bytes, package_sha) =
        read_json(&candidate_root.join("portable-package.json"), MIB)?;
    ensure!(
        package_asset["bytes"] == bytes
            && package_asset["sha256"] == package_sha
            && package["source"] == identity.source
            && package["target"] == "x86_64-pc-windows-msvc"
            && digest(&package["executable"], "sha256")? == digest(target, "application_sha256")?,
        "The portable package identity differs from the immutable candidate"
    );
    let profile = digest(target, "profile_sha256")?;
    ensure!(
        identity.package_profile_sha256 == profile,
        "The candidate component profile differs"
    );

    let fixtures_root = candidate_root.join("fixtures");
    let (fixtures, _, fixture_sha) =
        read_json(&fixtures_root.join("decode-fixtures.json"), 128 * 1024)?;
    ensure!(
        fixtures["schema_version"] == 1
            && fixtures["candidate_sha256"] == candidate_sha
            && bundle["decode_fixtures_sha256"] == fixture_sha,
        "The fixture corpus does not belong to the immutable candidate"
    );
    observations::validate_fixtures(&fixtures_root, &fixtures)?;
    if let Some(cuda) = fixtures.get(owner_case_inputs::cuda_filter::CORPUS_FIELD) {
        verify_cuda_fixture(cuda, &fixtures_root, &candidate, &package, profile)?;
    }
    let case_inputs = owner_case_inputs::authenticate(&candidate_root, &candidate, &bundle)?;
    Ok(PreparedFamily {
        candidate,
        bundle,
        package,
        fixtures,
        case_inputs,
        candidate_sha,
        bundle_sha,
    })
}

pub(super) fn component_profile_sha256(component: &Value) -> Result<String> {
    ensure!(component.is_object(), "Missing portable component manifest");
    let mut canonical = component.clone();
    canonical.sort_all_objects();
    let mut bytes = serde_json::to_vec(&canonical)?;
    bytes.push(b'\n');
    Ok(sha256(&bytes))
}

fn verify_cuda_fixture(
    record: &Value,
    root: &Path,
    candidate: &Value,
    package: &Value,
    profile: &str,
) -> Result<()> {
    use owner_case_inputs::cuda_filter::{FIXTURE, MAX_FILE, source_archive};
    let source = &record["source"];
    let bytes = read_file(&root.join(FIXTURE), MAX_FILE)?;
    ensure!(
        source["file"] == FIXTURE
            && source["bytes"] == bytes.len() as u64
            && digest(source, "sha256")? == sha256(&bytes),
        "The protected CUDA fixture differs from its recorded media bytes"
    );
    let component = &package["component"];
    let archive = source_archive(candidate)?;
    ensure!(
        component_profile_sha256(component)? == profile
            && digest(record, "profile_sha256")? == profile
            && record["source_archive"] == archive
            && package["source_archive"]["sha256"] == archive["sha256"]
            && package["source_archive"]["bytes"] == archive["bytes"],
        "CUDA preparation does not identify the authenticated component and source archive"
    );
    for (path, key) in [
        ("bin/ffmpeg.exe", "ffmpeg_sha256"),
        ("bin/ffprobe.exe", "ffprobe_sha256"),
    ] {
        let expected = one(&component["files"], "path", path)?;
        ensure!(
            digest(record, key)? == digest(expected, "sha256")?,
            "CUDA preparation did not measure the authenticated package component {path}"
        );
    }
    Ok(())
}
